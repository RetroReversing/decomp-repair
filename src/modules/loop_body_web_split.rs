//! loop_body_web_split.py: a loop body's reused names split by web (a block pointer reassigned per record, a constant
//! holder shared with a count). Complete for every argument; `variants` answers `None` only where the brace-pair kernel
//! hands back (never for in-range arguments).
use super::arm_block_support::{brace_pairs, mentions, statements};
use super::csource::{sl, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, re, rstrip};
use super::wave3_m_util::{fullmatch, grp, rfind_ch, span};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::HashSet;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "loop_body_web_split";
const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const QUALS: &str = r"(?:(?:unsigned|signed|const|volatile|struct|union)\s+)*";

fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn fresh_name(clean: &[char], var: &[char], number: usize, taken: &mut HashSet<String>) -> Option<Text> {
    let v = st(var);
    for fresh in [format!("{v}{number}"), format!("{v}_{number}"), format!("{v}_{number}_")] {
        if !taken.contains(&fresh) && re(&format!(r"\b{fresh}\b")).search(clean, 0).is_none() {
            taken.insert(fresh.clone());
            return Some(cs(&fresh));
        }
    }
    None
}

fn head_declaration(clean: &[char], part: &View, var: &[char]) -> Option<(Text, Text)> {
    let head = format!(r"({QUALS}{IDENT})\s+(\**\s*{IDENT}[^;{{}}]*);");
    for (start, end) in statements(clean, part.opening as isize + 1, part.end as isize - 1).unwrap_or_default() {
        let text = strip(sl(clean, start, end)).to_vec();
        let found = fullmatch(&[&cs(&head)], 0, &text)?;
        let decls = grp(&text, &found, 2).unwrap();
        for declarator in decls.split(|&c| c == ',') {
            if let Some(hit) = fullmatch(&[&cs(&format!(r"\s*(\**)\s*({IDENT})\s*"))], 0, declarator) {
                if grp(declarator, &hit, 2).unwrap() == var {
                    return Some((strip(grp(&text, &found, 1).unwrap()).to_vec(), grp(declarator, &hit, 1).unwrap().to_vec()));
                }
            }
        }
    }
    None
}

fn loop_head(clean: &[char], opening: usize) -> Option<(usize, Text)> {
    let head = rstrip(&clean[..opening]).to_vec();
    if re(r"\bdo$").search(&head, 0).is_some() { return Some((head.len() - 2, vec![])); }
    if head.last() != Some(&')') { return None; }
    let (mut depth, mut at) = (0i64, head.len());
    while at > 0 {
        at -= 1;
        depth += (head[at] == ')') as i64 - (head[at] == '(') as i64;
        if depth == 0 { break; }
    }
    let before = rstrip(&clean[..at]).to_vec();
    let kw = re(r"\b(for|while)$").search(&before, 0)?;
    Some((span(&kw, 0).0, clean[at..head.len()].to_vec()))
}

fn loop_end(clean: &[char], closing: usize, start: usize) -> Option<(usize, Text)> {
    if sl(clean, start, start + 2) != cs("do") { return Some((closing + 1, vec![])); }
    let rest = sl(clean, closing + 1, clean.len());
    let tail = re(r"\s*while\s*\(").match_at(rest, 0)?;
    let (mut at, mut depth) = (closing + 1 + tail[1].unwrap(), 1i64);
    while at < clean.len() && depth != 0 {
        depth += (clean[at] == '(') as i64 - (clean[at] == ')') as i64;
        at += 1;
    }
    let semi = re(r"\s*;").match_at(sl(clean, at, clean.len()), 0)?;
    Some((at + semi[1].unwrap(), sl(clean, closing + 1, at).to_vec()))
}

fn assigns(text: &[char], var: &[char]) -> bool {
    let n = esc(var);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(text, 0).is_some()
        || re(&format!(r"(?<![\w.>]){n}\s*(?:\+\+|--)")).search(text, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{n}\b")).search(text, 0).is_some()
}

fn indent_of(source: &[char], start: usize) -> Text {
    let line = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn pointer_edits(source: &[char], clean: &[char], block: (usize, usize), units: &[(usize, usize)], body: &[char]) -> Vec<Vec<Edit>> {
    let mut out = vec![];
    let plain_decl = cs(&format!(r"{QUALS}{IDENT}\s*\**\s*{IDENT}\s*(?:=[^;{{}}]*)?;"));
    let mut declarations = vec![];
    for &(start, end) in units {
        if fullmatch(&[&plain_decl], 0, strip(sl(clean, start, end))).is_none() { break; }
        declarations.push((start, end));
    }
    let decl_re = cs(&format!(r"({QUALS}{IDENT})\s*(\*+)\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    for (start, end) in declarations {
        let dt = strip(sl(clean, start, end)).to_vec();
        let Some(hit) = fullmatch(&[&decl_re], 0, &dt) else { continue };
        let var = grp(&dt, &hit, 3).unwrap().to_vec();
        let v = esc(&var);
        if re(&format!(r"(?&)\s*{v}\b")).search(body, 0).is_some() { continue; }
        let mut sites: Option<Vec<(usize, usize)>> = Some(vec![]);
        for &(us, ue) in units {
            if us <= start { continue; }
            let text = sl(clean, us, ue);
            let t = strip(text);
            let plain = fullmatch(&[&cs(&format!(r"{v}\s*=(?!=)\s*([^;{{}}]+);"))], 0, t);
            match plain {
                Some(p) if mentions(grp(t, &p, 1).unwrap(), &var).is_empty() => sites.as_mut().unwrap().push((us, ue)),
                _ => if assigns(text, &var) { sites = None; break; },
            }
        }
        let Some(sites) = sites.filter(|s| !s.is_empty()) else { continue };
        let (mut edits, mut names, mut taken): (Option<Vec<Edit>>, Vec<Text>, HashSet<String>) = (Some(vec![]), vec![], HashSet::new());
        for (k, &(ss, se)) in sites.iter().enumerate() {
            let number = k + 2;
            let Some(fresh) = fresh_name(clean, &var, number, &mut taken) else { edits = None; break };
            names.push(fresh.clone());
            let stop = if number - 1 < sites.len() { sites[number - 1].0 } else { block.1 };
            let seg = sl(clean, ss, se);
            let off = (0..seg.len()).find(|&i| seg[i..].starts_with(&var)).unwrap_or(0);
            let lhs = ss + off;
            let e = edits.as_mut().unwrap();
            e.push((lhs, lhs + var.len(), fresh.clone()));
            for at in mentions(sl(clean, se, stop), &var) { e.push((se + at, se + at + var.len(), fresh.clone())); }
        }
        let Some(mut edits) = edits.filter(|e| !e.is_empty()) else { continue };
        let indent = indent_of(source, start);
        let mut added: Text = vec![];
        for f in &names {
            added.extend(cs("\n"));
            added.extend(indent.iter());
            added.extend(grp(&dt, &hit, 1).unwrap());
            added.extend(cs(" "));
            added.extend(grp(&dt, &hit, 2).unwrap());
            added.extend(f.iter());
            added.extend(cs(";"));
        }
        edits.push((end, end, added));
        out.push(edits);
    }
    out
}

fn holder_edits(source: &[char], clean: &[char], part: &View, block: (usize, usize), units: &[(usize, usize)], header: &[char], after: usize) -> Vec<Vec<Edit>> {
    let mut out = vec![];
    let body = sl(clean, block.0 + 1, block.1).to_vec();
    let mut seen: HashSet<Text> = HashSet::new();
    let setter = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*{LITERAL}\s*;"));
    for &(us, ue) in units {
        let text = sl(clean, us, ue).to_vec();
        for hit in setter.find_all(&text) {
            let var = grp(&text, &hit, 1).unwrap().to_vec();
            if !seen.insert(var.clone()) { continue; }
            let v = esc(&var);
            let Some((type_, stars)) = head_declaration(clean, part, &var) else { continue };
            if re(&format!(r"(?&)\s*{v}\b")).search(sl(clean, part.opening, part.end), 0).is_some() { continue; }
            if !mentions(header, &var).is_empty() { continue; }
            let (mut writes, mut first, mut ok) = (0, None::<bool>, true);
            for &(s, e) in units {
                let text = sl(clean, s, e);
                if mentions(text, &var).is_empty() { continue; }
                let plain = fullmatch(&[&cs(&format!(r"{v}\s*=(?!=)\s*{LITERAL}\s*;"))], 0, strip(text)).is_some();
                if first.is_none() { first = Some(plain); }
                if plain { writes += 1; } else if assigns(text, &var) { ok = false; break; }
            }
            if !ok || first != Some(true) || writes < 2 { continue; }
            let later = mentions(sl(clean, after, part.end), &var);
            if let Some(&l) = later.first() {
                let at = after + l;
                let rest = sl(clean, at, clean.len());
                match re(&format!(r"{v}\s*=(?!=)\s*([^;{{}}]+);")).match_at(rest, 0) {
                    Some(line) if mentions(grp(rest, &line, 1).unwrap(), &var).is_empty() => {}
                    _ => continue,
                }
            } else if mentions(sl(clean, part.opening, block.0), &var).is_empty() {
                continue;
            }
            let Some(fresh) = fresh_name(clean, &var, 2, &mut HashSet::new()) else { continue };
            let mut edits: Vec<Edit> = mentions(&body, &var).iter().map(|&at| (block.0 + 1 + at, block.0 + 1 + at + var.len(), fresh.clone())).collect();
            let nl = (block.0..clean.len()).find(|&i| clean[i] == '\n').map_or(0, |p| p + 1);
            let lead: Text = source[nl.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let lead = if lead.is_empty() { cs("    ") } else { lead };
            let mut added = lead;
            added.extend(type_.iter());
            added.extend(cs(" "));
            added.extend(stars.iter());
            added.extend(fresh.iter());
            added.extend(cs(";\n"));
            edits.push((nl, nl, added));
            out.push(edits);
        }
    }
    out
}

/// `variants(source, name)`; `None` only if the brace-pair kernel hands back.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = sl(clean, part.opening, part.end).to_vec();
    let pairs = brace_pairs(clean, part.opening as isize, part.end as isize)?;
    let label = rx(&[&cs(&format!(r"^[ \t]*({IDENT})[ \t]*:(?![:>])"))], MULTILINE);
    let Some(mut pairs) = pairs.filter(|p| !p.is_empty()) else { return Some(vec![]) };
    if re(r"\bgoto\b").search(&body, 0).is_some() || label.find_all(&body).iter().any(|h| {
        let w = grp(&body, h, 1).unwrap();
        w != cs("case").as_slice() && w != cs("default").as_slice()
    }) { return Some(vec![]); }
    let mut out: Vec<(String, Text)> = vec![];
    let mut offer = |edits: &[Edit], out: &mut Vec<(String, Text)>| {
        let text = edit(source, edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) { out.push((FAMILY.to_string(), text)); }
    };
    pairs.sort();
    for block in pairs {
        if block.0 == part.opening { continue; }
        let Some(lp) = loop_head(clean, block.0) else { continue };
        let Some((after, condition)) = loop_end(clean, block.1, lp.0) else { continue };
        let units = statements(clean, block.0 as isize + 1, block.1 as isize).unwrap_or_default();
        let pointers = pointer_edits(source, clean, block, &units, sl(clean, block.0 + 1, block.1));
        let header: Text = [lp.1.clone(), condition].concat();
        let holders = holder_edits(source, clean, &part, block, &units, &header, after);
        for e in pointers.iter().chain(holders.iter()) { offer(e, &mut out); }
        if !pointers.is_empty() && !holders.is_empty() {
            let all: Vec<Edit> = pointers.iter().chain(holders.iter()).flatten().cloned().collect();
            offer(&all, &mut out);
        }
    }
    let _ = close;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_body_web_split.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
