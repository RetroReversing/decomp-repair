//! gbi_stale_draft.py: m2c's display-list draft whose cursor global stands for a value it no longer holds, written as the SDK's
//! macros. Ported in full (`variants`, `loops` and the helpers). `Err` (answered `ni`) where gbi_macro_commands' helpers or the
//! Python raise (an unbalanced `}`, an out-of-range scan).
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::display_cursor_record_repairs::statements;
use super::gbi_macro_commands::{variants as macro_variants, variants_inner};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice};
use super::returned_gfx_cursor::plain_fields;
use super::wave3_m_util::{grp, strip};
use super::{cs, escape, rx};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "gbi_stale_cursor";
const LOOPS_FAMILY: &str = "gbi_stale_cursor_loops";
const MACRO: &str = r"g(?:DP|SP)\w+|gRawWords";
const MACRO_FAMILY: &str = "gbi_macro_commands";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn contains_str(t: &[char], s: &str) -> bool {
    let n = cs(s);
    n.is_empty() || t.windows(n.len()).any(|w| w == &n[..])
}
fn replace_all(t: &[char], r: &crate::pyre::Regex, repl: &[char]) -> Text {
    let (mut out, mut last) = (vec![], 0);
    for m in r.find_all(t) {
        out.extend_from_slice(&t[last..m[0].unwrap()]);
        out.extend_from_slice(repl);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&t[last..]);
    out
}
fn line_start(clean: &[char], at: usize) -> usize {
    clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}
fn leading(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}
fn dedup<T: PartialEq + Clone>(v: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

fn call_regex() -> crate::pyre::Regex {
    re(&format!(r"\b(?!(?:if|while|for|switch|return|sizeof|M2C_FIELD)\b)(?!__repair)({IDENT})\s*\("))
}

fn reads(source: &[char], name: &[char], cursor: &[char], kind: &[char], stale: bool) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let c = esc(cursor);
    let mention = re(&format!(r"(?<![\w.>])\b{c}\b"));
    let write = rx(&[&cs(&c), &cs(r"\s*(?P<op>[+-])?=(?!=)\s*")], 0);
    let read = rx(&[&cs(&format!(r"(?:(?P<x>{IDENT})\s*=\s*{c}\s*;)\Z"))], 0);
    let call = call_regex();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut decls: Vec<Text> = vec![];
    let mut current: Option<Text> = None;
    let mut fresh = false;
    let mut previous: Option<usize> = None;

    let declare = |at: usize, edits: &mut Vec<(usize, usize, Text)>, decls: &mut Vec<Text>| -> R<Text> {
        let local = (1..1000).map(|k| cs(&format!("_cur{k}"))).find(|n| !contains_str(clean, &n.iter().collect::<String>()) && !decls.contains(n)).ok_or(())?;
        decls.push(local.clone());
        let line = line_start(clean, at);
        let mut r = local.clone();
        r.extend(cs(" = "));
        r.extend_from_slice(cursor);
        r.extend(cs(";\n"));
        r.extend(leading(&clean[line..at]));
        edits.push((at, at, r));
        Ok(local)
    };

    for (a, b) in statements(clean, start, end) {
        let text = &clean[a..b];
        if let Some(p) = previous {
            if p <= a && clean[p..a].iter().any(|&c| c == '{' || c == '}') {
                current = None;
            }
        }
        previous = Some(b);
        if let Some(hit) = write.match_at(text, 0) {
            let opi = write.names["op"];
            let hit_end = hit[1].unwrap();
            if hit[2 * opi].is_some() {
                let op = text[hit[2 * opi].unwrap()];
                if current.is_none() || !fresh {
                    current = Some(declare(a, &mut edits, &mut decls)?);
                }
                let mut r = cursor.to_vec();
                r.extend(cs(" = "));
                r.extend_from_slice(current.as_ref().unwrap());
                r.push(' ');
                r.push(op);
                r.push(' ');
                r.extend_from_slice(strip(&source[a + hit_end..b - 1]));
                r.push(';');
                edits.push((a, b, r));
            } else {
                let found = finditer(&mention, text, hit_end, text.len());
                if !found.is_empty() {
                    if current.is_none() {
                        current = Some(declare(a, &mut edits, &mut decls)?);
                    }
                    for m in &found {
                        edits.push((a + m[0].unwrap(), a + m[1].unwrap(), current.clone().unwrap()));
                    }
                }
            }
            fresh = false;
            if !stale {
                current = None;
            }
            continue;
        }
        if call.search(text, 0).is_some() {
            current = None;
        }
        if let Some(hit) = read.match_at(text, 0) {
            current = Some(grp(text, &hit, read.names["x"]).unwrap().to_vec());
            fresh = true;
            continue;
        }
        if mention.search(text, 0).is_some() {
            if current.is_none() {
                current = Some(declare(a, &mut edits, &mut decls)?);
                fresh = true;
            }
            for m in mention.find_all(text) {
                edits.push((a + m[0].unwrap(), a + m[1].unwrap(), current.clone().unwrap()));
            }
        }
    }
    if edits.is_empty() {
        return Ok(source.to_vec());
    }
    if !decls.is_empty() {
        let mut r = vec![];
        for d in &decls {
            r.extend(cs("\n    "));
            r.extend_from_slice(kind);
            r.extend(cs(" *"));
            r.extend_from_slice(d);
            r.push(';');
        }
        edits.push((start, start, r));
    }
    Ok(edit(source, &edits))
}

fn unused_reads(source: &[char]) -> Text {
    let mut source = source.to_vec();
    let mut locals: Vec<Text> = re(r"\b_cur\d+\b").find_all(&source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    locals.sort();
    locals.dedup();
    for local in locals {
        let l = esc(&local);
        if re(&format!(r"\b{l}\b")).find_all(&source).len() == 1 {
            source = replace_all(&source, &re(&format!(r"\n[ \t]*\w+ \*{l};")), &[]);
        }
    }
    source
}

fn commands(source: &[char], name: &[char], header: &[char]) -> R<Vec<Text>> {
    let plain = plain_fields(source, name).filter(|t| !t.is_empty()).unwrap_or_else(|| source.to_vec());
    let Some(part) = view(&plain, name) else { return Ok(vec![]) };
    let head = slice(&part.clean, 0, part.opening);
    let pointer = re_m(&format!(r"^[ \t]*extern\s+(void|char|s8|u8|s32|u32|int|unsigned|Gfx)\s*\*\s*(?:volatile\s+)?({IDENT})\s*;"));
    let pointers: Vec<(Text, Text)> = pointer.find_all(head).iter().map(|m| (grp(head, m, 2).unwrap().to_vec(), grp(head, m, 1).unwrap().to_vec())).collect();
    if pointers.is_empty() {
        return Ok(vec![]);
    }
    let known: Vec<Text> = macro_variants(source, name, header)?.into_iter().map(|(_, t)| t).collect();
    let mut out: Vec<Text> = vec![];
    for stale in [true, false] {
        let mut text = plain.clone();
        for (cursor, kind) in &pointers {
            text = reads(&text, name, cursor, kind, stale)?;
        }
        if text == source {
            continue;
        }
        let child = variants_inner(&text, name, header)?.into_iter().find(|(f, _)| f == MACRO_FAMILY).map(|(_, c)| c);
        if let Some(child) = child.filter(|c| !c.is_empty()) {
            if !known.contains(&child) {
                let child = unused_reads(&child);
                if !out.contains(&child) {
                    out.push(child);
                }
            }
        }
    }
    Ok(out)
}

fn merge_webs(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let region = slice(&part.clean, part.opening, part.end);
    let mut declared: Vec<(Text, Text)> = vec![];
    for m in re_m(&format!(r"^[ \t]*({IDENT})\s+(var_\w+)\s*;")).find_all(region) {
        let (t, n) = (grp(region, &m, 1).unwrap().to_vec(), grp(region, &m, 2).unwrap().to_vec());
        match declared.iter_mut().find(|d| d.0 == n) {
            Some(d) => d.1 = t,
            None => declared.push((n, t)),
        }
    }
    let mut source = source.to_vec();
    let first_re = re(r"(var_[a-z]+\d*)_\d+\Z");
    for (web, kind) in &declared {
        let Some(m) = first_re.match_at(web, 0) else { continue };
        let base = grp(web, &m, 1).unwrap().to_vec();
        if declared.iter().find(|d| d.0 == base).map(|d| &d.1) == Some(kind) {
            source = replace_all(&source, &re(&format!(r"\n[ \t]*{}\s+{}\s*;", esc(kind), esc(web))), &[]);
            source = replace_all(&source, &re(&format!(r"\b{}\b", esc(web))), &base);
        }
    }
    source
}

fn parameters(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = slice(&part.clean, 0, part.opening);
    let heads = re(&format!(r"\b{}\s*\(([^()]*)\)", esc(name))).find_all(head);
    let Some(last) = heads.last() else { return vec![] };
    let args = grp(head, last, 1).unwrap();
    let mut found: Vec<(Text, Text)> = vec![];
    for piece in args.split(|&c| c == ',') {
        let words: Vec<&[char]> = piece.split(|c| crate::scan::py_isspace(*c)).filter(|p| !p.is_empty()).collect();
        if words.len() >= 2 && re(&format!(r"(?:{IDENT})\Z")).match_at(words[words.len() - 1], 0).is_some() {
            let kind = words[..words.len() - 1].join(&' ');
            let n = words[words.len() - 1].to_vec();
            match found.iter_mut().find(|f| f.0 == n) {
                Some(f) => f.1 = kind,
                None => found.push((n, kind)),
            }
        }
    }
    found
}

fn copy_parameters(source: &[char], name: &[char]) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let params = parameters(source, name);
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let fixed: Vec<&Text> = params
        .iter()
        .map(|p| &p.0)
        .filter(|p| {
            let e = esc(p);
            re(&format!(r"(?:(?&)\s*{e}\b|\b{e}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{e}\s*(?:\+\+|--))")).search(body, 0).is_none()
        })
        .collect();
    let pairs = brace_pairs(clean, part.opening as isize, part.end as isize).ok_or(())?.unwrap_or_default();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut copied: Vec<(Text, Text)> = vec![];
    let mut taken: Vec<usize> = vec![];
    let do_re = re(r"\bdo\s*\{");
    let seed_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*;"));
    for lp in do_re.find_all(&clean[..part.end]) {
        if lp[0].unwrap() < part.opening {
            continue;
        }
        let opening = lp[1].unwrap() - 1;
        let Some(&(_, closing)) = pairs.iter().find(|p| p.0 == opening) else { continue };
        let inside = &clean[opening..closing];
        let stepped: Vec<Text> = re(&format!(r"\b({IDENT})\s*\+=")).find_all(inside).iter().map(|m| grp(inside, m, 1).unwrap().to_vec()).collect();
        let before = &clean[..lp[0].unwrap()];
        let seeds: Vec<Vec<Option<usize>>> = seed_re
            .find_all(before)
            .into_iter()
            .filter(|m| m[0].unwrap() > part.opening && stepped.contains(&grp(before, m, 1).unwrap().to_vec()) && params.iter().any(|p| p.0 == grp(before, m, 2).unwrap()))
            .collect();
        let Some(seed) = seeds.iter().max_by_key(|m| m[0].unwrap()) else { continue };
        let seed_p = grp(before, seed, 2).unwrap().to_vec();
        let mut new: Vec<Text> = vec![];
        for (p, _) in &params {
            let uses = re(&format!(r"(?<![\w.>])\b{}\b", esc(p))).find_all(inside);
            if *p == seed_p || !fixed.contains(&p) || uses.is_empty() {
                continue;
            }
            let local = match copied.iter().find(|c| &c.0 == p) {
                Some(c) => c.1.clone(),
                None => {
                    let mut l = p.clone();
                    l.extend(cs("_copy"));
                    copied.push((p.clone(), l.clone()));
                    l
                }
            };
            if re(&format!(r"\b{}\b", esc(&local))).search(clean, 0).is_some() {
                return Ok(source.to_vec());
            }
            let mut stmt = local.clone();
            stmt.extend(cs(" = "));
            stmt.extend_from_slice(p);
            stmt.push(';');
            new.push(stmt);
            for m in &uses {
                if !taken.contains(&(opening + m[0].unwrap())) {
                    edits.push((opening + m[0].unwrap(), opening + m[1].unwrap(), local.clone()));
                }
            }
            for m in &uses {
                taken.push(opening + m[0].unwrap());
            }
        }
        if !new.is_empty() {
            let line = line_start(clean, seed[0].unwrap());
            let indent = leading(&clean[line..]);
            let mut r = vec![];
            for t in &new {
                r.push('\n');
                r.extend_from_slice(&indent);
                r.extend_from_slice(t);
            }
            edits.push((seed[1].unwrap(), seed[1].unwrap(), r));
        }
    }
    if edits.is_empty() {
        return Ok(source.to_vec());
    }
    let mut decl = vec![];
    for (p, local) in &copied {
        let kind = &params.iter().find(|x| &x.0 == p).unwrap().1;
        decl.extend(cs("\n    "));
        decl.extend_from_slice(kind);
        decl.push(' ');
        decl.extend_from_slice(local);
        decl.push(';');
    }
    edits.push((part.opening + 1, part.opening + 1, decl));
    Ok(edit(source, &edits))
}

fn below_commands(source: &[char]) -> Text {
    let moved = re(&format!(
        r"((?:\n[ \t]*{IDENT}\s*=\s*(?:{IDENT}|\d+)\s*;)+)((?:\n[ \t]*(?:{MACRO})\s*\([^;{{}}]*\);)+)(?=\s*if\s*\()"
    ));
    let assign = re(&format!(r"({IDENT})\s*=\s*(?:{IDENT}|\d+)\s*;"));
    let (mut out, mut last) = (vec![], 0);
    for m in moved.find_all(source) {
        out.extend_from_slice(&source[last..m[0].unwrap()]);
        let (set, cmds) = (grp(source, &m, 1).unwrap(), grp(source, &m, 2).unwrap());
        let names: Vec<Text> = assign.find_all(set).iter().map(|a| grp(set, a, 1).unwrap().to_vec()).collect();
        if names.iter().any(|n| re(&format!(r"\b{}\b", esc(n))).search(cmds, 0).is_some()) {
            out.extend_from_slice(&source[m[0].unwrap()..m[1].unwrap()]);
        } else {
            out.extend_from_slice(cmds);
            out.extend_from_slice(set);
        }
        last = m[1].unwrap();
    }
    out.extend_from_slice(&source[last..]);
    out
}

fn for_loops(source: &[char], name: &[char]) -> Text {
    let params = parameters(source, name);
    let clean = blank(source);
    let guarded = re(&format!(
        r"\n([ \t]*)if\s*\(\s*({IDENT})\s*(?:!=|>)\s*0\s*\)\s*\{{\s*do\s*\{{([^{{}}]*)\}}\s*while\s*\(\s*({IDENT})\s*<\s*(\2)\s*\)\s*;\s*\}}"
    ));
    let mut edits = vec![];
    for hit in guarded.find_all(&clean) {
        let (indent, n, i) = (grp(&clean, &hit, 1).unwrap().to_vec(), grp(&clean, &hit, 2).unwrap().to_vec(), grp(&clean, &hit, 4).unwrap().to_vec());
        let ty = params.iter().find(|p| p.0 == n).map(|p| p.1.iter().collect::<String>()).unwrap_or_default();
        let unsigned = ty == "u32" || ty == "unsigned" || ty == "unsigned int";
        let ie = esc(&i);
        if !unsigned || re(&format!(r"\b{ie}\s*=\s*0\s*;")).search(&clean[..hit[0].unwrap()], 0).is_none() {
            continue;
        }
        let body = &source[hit[6].unwrap()..hit[7].unwrap()];
        let Some(step) = re(&format!(r"\n[ \t]*(?:{ie}\s*\+=\s*1|{ie}\+\+)\s*;")).search(body, 0) else { continue };
        let joined: Text = [&body[..step[0].unwrap()], &body[step[1].unwrap()..]].concat();
        let body = rstrip(&joined).to_vec();
        if re(&format!(r"\b{ie}\b")).search(&body, 0).is_some() {
            continue;
        }
        let body: Text = {
            let from = cs("\n    ");
            let (mut o, mut k) = (vec![], 0);
            while k < body.len() {
                if body[k..].starts_with(&from) {
                    o.push('\n');
                    k += from.len();
                } else {
                    o.push(body[k]);
                    k += 1;
                }
            }
            o
        };
        let mut r = cs("\n");
        r.extend_from_slice(&indent);
        r.extend(cs("for (; "));
        r.extend_from_slice(&i);
        r.extend(cs(" < "));
        r.extend_from_slice(&n);
        r.extend(cs("; "));
        r.extend_from_slice(&i);
        r.extend(cs("++) {"));
        r.extend(body);
        r.push('\n');
        r.extend_from_slice(&indent);
        r.push('}');
        edits.push((hit[0].unwrap(), hit[1].unwrap(), r));
    }
    if edits.is_empty() { source.to_vec() } else { edit(source, &edits) }
}

/// `loops(source, name)`: the finished loops, then the webs and parameter copies alone; nothing when the source runs no macro.
pub fn loops(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(&format!(r"\b(?:{MACRO})\s*\(")).search(slice(&part.clean, part.opening, part.end), 0).is_none() {
        return Ok(vec![]);
    }
    let copies = copy_parameters(&merge_webs(source, name), name)?;
    if copies == source || !contains_str(&copies, "_copy") {
        return Ok(vec![]);
    }
    let finished = for_loops(&below_commands(&copies), name);
    Ok(dedup([finished, copies].into_iter().filter(|t| t != source).collect()))
}

/// `variants(source, name, header='')`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let children: Vec<(String, Text)> = commands(source, name, header)?.into_iter().map(|c| (FAMILY.to_string(), c)).collect();
    let mut bases: Vec<Text> = children.iter().take(1).map(|(_, c)| c.clone()).collect();
    bases.push(source.to_vec());
    let mut finished: Vec<(String, Text)> = vec![];
    for base in &bases {
        finished.extend(loops(base, name)?.into_iter().map(|c| (LOOPS_FAMILY.to_string(), c)));
    }
    let mut out = children;
    out.extend(dedup(finished));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_stale_draft.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))),
        "gbi_stale_draft.loops" => Some(loops(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |t| s(t)))),
        _ => None,
    }
}
