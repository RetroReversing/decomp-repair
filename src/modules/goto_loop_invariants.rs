//! goto_loop_invariants.py: a backward-goto loop written the way the game wrote a real loop (`do { } while`), with the
//! cached parameter-derived locals written at their uses. Complete for every argument (`variants(source, name, header='')`);
//! `None` where Python raises (the rewritten function cannot be viewed again). One order is fixed where Python iterates a
//! `set` of identifiers (sorted here): it only matters when one identifier's replacement names another being replaced.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{re, re_m, Edit};
use super::wave3_m_util::{finditer, fullmatch, grp, lstrip, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "goto_loop_invariants";
const FRESH: &str = "__repair_loop_stage";
const TYPE: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|int|short|char)";

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}
fn s_of(x: &[char]) -> String {
    x.iter().collect()
}
fn contains(hay: &[char], needle: &[char]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

fn balanced(text: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in text {
        depth += (c == '{') as i64 - (c == '}') as i64;
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

fn written(name: &str, text: &[char]) -> bool {
    re(&format!(r"\b{name}\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{name}\b|(?&)\s*{name}\b")).search(text, 0).is_some()
}

struct Lp {
    label_start: usize,
    label_end: usize,
    gs: usize,
    ge: usize,
    cond: Text,
}

/// `_loop(part)`.
fn find_loop(part: &View) -> Option<Lp> {
    let body = part.body();
    let labels = finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*:(?!:)[ \t]*")), body, 0, body.len());
    for label in labels {
        let name = grp(body, &label, 1).unwrap();
        if name == cs("default") {
            continue;
        }
        let n = s_of(name);
        let gotos = re(&format!(r"\bgoto\s+{n}\s*;")).find_all(body);
        let lend = label[1].unwrap();
        let after = sl(body, lend, body.len());
        let closing = re(&format!(r"\bif\s*\(([^;{{}}]*)\)\s*goto\s+{n}\s*;")).search(after, 0);
        let Some(closing) = closing else { continue };
        if gotos.len() != 1 || gotos[0][0].unwrap() < lend {
            continue;
        }
        let start = lend + closing[0].unwrap();
        if balanced(sl(body, lend, start)) && !lstrip(sl(body, lend + closing[1].unwrap(), body.len())).starts_with(&cs("else")) {
            return Some(Lp {
                label_start: label[0].unwrap(),
                label_end: lend,
                gs: start,
                ge: lend + closing[1].unwrap(),
                cond: grp(after, &closing, 1).unwrap().to_vec(),
            });
        }
    }
    None
}

fn ident_set(x: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(x).iter().map(|m| x[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn sub_all(pattern: &crate::pyre::Regex, text: &[char], repl: &[char]) -> Text {
    let mut out = vec![];
    let mut last = 0;
    for m in pattern.find_all(text) {
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        out.extend_from_slice(repl);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    out
}

/// `_stages(part, label, loop_end)`: (assignment match span `(start, end)`, name, expression).
fn stages(part: &View, lp: &Lp, loop_end: usize) -> Vec<(usize, usize, Text, Text)> {
    let body = part.body();
    let before = sl(body, 0, lp.label_start);
    let mut found: Vec<Caps> = vec![];
    let all = finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*([^;{{}}=]*?)\s*;[ \t]*\n?")), before, 0, before.len());
    for m in all.into_iter().rev() {
        let stop = if let Some(last) = found.last() {
            m[1].unwrap() != last[0].unwrap()
        } else {
            !strip(sl(before, m[1].unwrap(), before.len())).is_empty()
        };
        if stop {
            break;
        }
        found.push(m);
    }
    let inside = sl(body, lp.label_end, loop_end);
    let mut out = vec![];
    let skip: BTreeSet<Text> = ["u8", "u16", "u32", "s8", "s16", "s32"].iter().map(|x| cs(x)).collect();
    for m in found {
        let name = grp(before, &m, 1).unwrap().to_vec();
        let mut expr = grp(before, &m, 2).unwrap().to_vec();
        for ident in ident_set(&expr.clone()) {
            let id = s_of(&ident);
            let copy = re(&format!(r"(?:\b{TYPE}\s+(?:{IDENT}\s*(?:=[^;,]*)?,\s*)*|,\s*){id}\s*=\s*({IDENT})\s*[;,]"))
                .search(before, 0);
            if let Some(copy) = copy {
                let c1 = grp(before, &copy, 1).unwrap();
                if written(&id, inside)
                    && !written(&s_of(c1), body)
                    && !written(&id, sl(body, copy[1].unwrap(), lp.label_start))
                {
                    expr = sub_all(&re(&format!(r"\b{id}\b")), &expr, c1);
                }
            }
        }
        let n = s_of(&name);
        let mut outside = sl(body, 0, m[0].unwrap()).to_vec();
        outside.extend_from_slice(sl(body, m[1].unwrap(), lp.label_start));
        outside.extend_from_slice(sl(body, loop_end, body.len()));
        let outside = sub_all(&re(&format!(r"\b{TYPE}\s+{n}\s*(?:=[^;,]*)?;")), &outside, &[]);
        if re(&format!(r"\b{n}\b")).search(&outside, 0).is_some() {
            continue;
        }
        let uncast = sub_all(&re(&format!(r"\(\s*{TYPE}\s*\)")), &expr, &[]);
        if re(&format!(r"\b{IDENT}\s*\(")).search(&uncast, 0).is_some()
            || re(r"[\[\]*]|->|\+\+|--").search(&expr, 0).is_some()
            || written(&n, inside)
            || ident_set(&expr).difference(&skip).any(|i| written(&s_of(i), inside))
            || re(&format!(r"\b{n}\b")).search(inside, 0).is_none()
        {
            continue;
        }
        out.push((m[0].unwrap(), m[1].unwrap(), name, expr));
    }
    out
}

/// `_declaration(part, name)`: the span of the one declaration statement.
fn declaration(part: &View, name: &[char]) -> Option<(usize, usize)> {
    let body = part.body();
    let hits = re_m(&format!(r"(?<![\w,])({TYPE})\s+{}\s*(?:=\s*[^;,{{}}]*)?;[ \t]*\n?", s_of(name))).find_all(body);
    if hits.len() == 1 { Some((hits[0][0].unwrap(), hits[0][1].unwrap())) } else { None }
}

fn stage_products(text: &[char], name: &[char]) -> Text {
    let Some(part) = view(text, name) else { return text.to_vec() };
    let Some(lp) = find_loop(&part) else { return text.to_vec() };
    let body = part.body();
    let inside = sl(body, lp.label_end, lp.gs);
    let prod = re_m(&format!(r"^[ \t]*{IDENT}\s*=\s*({IDENT}\s*\*\s*(?:0[xX][0-9a-fA-F]+|\d+))\s*;"));
    for product in finditer(&prod, inside, 0, inside.len()) {
        let p1 = grp(inside, &product, 1).unwrap();
        let escaped = s_of(&escape(p1)).replace("\\ ", "\\s*");
        let later: Vec<Caps> =
            finditer(&re(&escaped), inside, 0, inside.len()).into_iter().filter(|m| m[0].unwrap() >= product[1].unwrap()).collect();
        let Some(usage) = later.first() else { continue };
        let line = inside[..usage[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let base = part.opening + 1 + lp.label_end;
        let edits: Vec<Edit> = vec![
            (part.opening + 1, part.opening + 1, cs(&format!("\ns32 {FRESH};\n"))),
            (base + line, base + line, t(&[&cs(FRESH), &cs(" = "), p1, &cs(";\n")])),
            (base + usage[0].unwrap(), base + usage[1].unwrap(), cs(FRESH)),
        ];
        return edit(text, &edits);
    }
    text.to_vec()
}

fn narrow_calls(text: &[char], name: &[char]) -> Text {
    let Some(part) = view(text, name) else { return text.to_vec() };
    let Some(lp) = find_loop(&part) else { return text.to_vec() };
    let base = part.opening + 1 + lp.label_end;
    let body = sl(part.body(), lp.label_end, lp.gs);
    let mut calls: Vec<(Text, Vec<Vec<(usize, usize)>>)> = vec![];
    for call in finditer(&re(&format!(r"\b({IDENT})\s*\(")), body, 0, body.len()) {
        let (mut args, mut depth, mut start) = (vec![], 0i64, call[1].unwrap());
        for i in call[1].unwrap()..body.len() {
            let c = body[i];
            if c == '(' || c == '[' {
                depth += 1;
            } else if (c == ')' || c == ']') && depth != 0 {
                depth -= 1;
            } else if c == ')' {
                args.push((start, i));
                break;
            } else if c == ',' && depth == 0 {
                args.push((start, i));
                start = i + 1;
            }
        }
        let callee = grp(body, &call, 1).unwrap().to_vec();
        match calls.iter_mut().find(|c| c.0 == callee) {
            Some(c) => c.1.push(args),
            None => calls.push((callee, vec![args])),
        }
    }
    for (callee, sites) in calls {
        let lens: BTreeSet<usize> = sites.iter().map(|s| s.len()).collect();
        if sites.len() < 2 || lens.len() != 1 || sites[0].is_empty() {
            continue;
        }
        let head = sl(text, 0, part.opening);
        let Some(proto) = re_m(&format!(r"^[^\n(;{{}}]*\b{}\s*\(([^()]*)\)\s*;", s_of(&callee))).search(head, 0) else { continue };
        let inner = grp(head, &proto, 1).unwrap();
        let params: Vec<Text> = inner.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
        if params.len() != sites[0].len() || fullmatch(&[&cs(r"(?:s32|u32|int|unsigned int)")], 0, &params[params.len() - 1]).is_none() {
            continue;
        }
        let mut changes: Option<Vec<Edit>> = Some(vec![]);
        for site in &sites {
            let (start, end) = site[site.len() - 1];
            let seg = sl(body, start, end);
            let mask = crate::modules::wave3_m_util::fullmatch(
                &[&cs(r"(\s*)(.*?)\s*&\s*(?:0[xX][fF][fF]|255)\s*")],
                DOTALL,
                seg,
            );
            let Some(mask) = mask else {
                changes = None;
                break;
            };
            changes.as_mut().unwrap().push((base + start, base + end, t(&[&cs(" "), strip(grp(seg, &mask, 2).unwrap())])));
        }
        if let Some(mut changes) = changes {
            let last_param = &params[params.len() - 1];
            let rf = (0..=inner.len().saturating_sub(last_param.len())).rev().find(|&i| inner[i..].starts_with(last_param)).unwrap_or(0);
            let last = proto[2].unwrap() + rf;
            changes.push((last, last + last_param.len(), cs("u8")));
            return edit(text, &changes);
        }
    }
    text.to_vec()
}

/// `_convert(source, name)`: `Err` where Python raises.
fn convert(source: &[char], name: &[char]) -> Result<Option<Text>, ()> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let body = part.body();
    if re_m(r"\b(?:volatile|asm|__asm__|setjmp|longjmp|switch|case|default)\b|^\s*#").search(body, 0).is_some() {
        return Ok(None);
    }
    let Some(lp) = find_loop(&part) else { return Ok(None) };
    if re(r"\b(?:break|continue)\b").search(sl(body, lp.label_end, lp.gs), 0).is_some() {
        return Ok(None);
    }
    let ss = stages(&part, &lp, lp.gs);
    if ss.is_empty() {
        return Ok(None);
    }
    let base = part.opening + 1;
    let mut changes: Vec<Edit> = vec![
        (base + lp.label_start, base + lp.label_end, cs("do {\n")),
        (base + lp.gs, base + lp.ge, t(&[&cs("} while ("), &lp.cond, &cs(");")])),
    ];
    for (sstart, send, sname, expr) in &ss {
        let Some(decl) = declaration(&part, sname) else { return Ok(None) };
        if decl.0 > *sstart {
            return Ok(None);
        }
        changes.push((base + sstart, base + send, vec![]));
        changes.push((base + decl.0, base + decl.1, vec![]));
        let region = sl(body, lp.label_end, lp.gs);
        for u in re(&format!(r"\b{}\b", s_of(sname))).find_all(region) {
            let at = base + lp.label_end + u[0].unwrap();
            changes.push((at, at + sname.len(), t(&[&cs("("), expr, &cs(")")])));
        }
    }
    let text = edit(source, &changes);
    let again = view(&text, name).ok_or(())?;
    let fenced = re(r"do\s*\{\s*([^{};]*;)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    let region = sl(&text, again.opening, again.end);
    let mut mid = vec![];
    let mut last = 0;
    for m in fenced.find_all(region) {
        mid.extend_from_slice(&region[last..m[0].unwrap()]);
        mid.extend_from_slice(&region[m[2].unwrap()..m[3].unwrap()]);
        last = m[1].unwrap();
    }
    mid.extend_from_slice(&region[last..]);
    Ok(Some(t(&[sl(&text, 0, again.opening), &mid, sl(&text, again.end, text.len())])))
}

/// `variants(source, name, header='')`; `None`: Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if contains(&part.clean, &cs(FRESH)) {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = vec![];
    for narrow in [false, true] {
        for stage in [false, true] {
            let mut text = source.to_vec();
            if narrow {
                text = narrow_calls(&text, name);
            }
            if stage {
                text = stage_products(&text, name);
            }
            if (narrow || stage) && text == source {
                continue;
            }
            let Some(text) = convert(&text, name).ok()? else { continue };
            if !text.is_empty() && text != source && !out.contains(&text) {
                out.push(text);
            }
        }
    }
    Some(out.into_iter().rev().map(|x| (cs(FAMILY), x)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_loop_invariants.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
