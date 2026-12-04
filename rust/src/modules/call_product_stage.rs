//! call_product_stage.py: a call's product and the stores of its shifted result, written one step at a time through the
//! function's own locals. `variants(source, name)` answers every case.
use super::csource::{blank, find};
use super::dead_local_stage_repairs::{dead, loops_of};
use super::global_pointer_run_repairs::blocks;
use super::pattern_repairs::{close, finditer, slice, slice_from};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "call_product_stage";
const ID: &str = r"[A-Za-z_]\w*";
const CHOICES: usize = 3;
const LEAD: &str = r"(?<=[;{}])(?P<indent>\s*)";
const CALL: &str = r"(?P<call>(?P<callee>[A-Za-z_]\w*)\s*\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))";

/// `(start, end, text, more)`.
type Change = (usize, usize, Text, Vec<(usize, usize, Text)>);

struct Context {
    clean: Text,
    opening: usize,
    end: usize,
    blocks: Vec<(usize, usize)>,
    loops: Vec<(usize, usize)>,
    words: Vec<Text>,
}

fn rr(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn named<'a>(t: &'a [char], m: &[Option<usize>], r: &Regex, n: &str) -> Option<&'a [char]> {
    let g = r.names[n];
    match (m[2 * g], m[2 * g + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn start_of(m: &[Option<usize>], r: &Regex, n: &str) -> usize {
    m[2 * r.names[n]].unwrap()
}

fn product() -> Regex {
    rr(&format!(r"{LEAD}(?P<x>{ID})\s*=\s*{CALL}\s*(?:\*\s*(?P<by>{ID}))?\s*;"))
}
const MEMBER: &str = r"(?P<dest>[A-Za-z_]\w*(?:->|\.)[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*)";
fn shifted() -> Regex {
    rr(&format!(
        r"{LEAD}{MEMBER}\s*=\s*(?P<neg>-)?\s*(?:\(\s*(?P<x>{ID})\s*>>\s*(?P<k>\d+)\s*\)|(?P<y>{ID})\s*>>\s*(?P<j>\d+))\s*;"
    ))
}
fn negated() -> Regex {
    rr(&format!(r"{LEAD}{MEMBER}\s*=\s*-\s*(?P<x>{ID})\s*;"))
}

fn context(source: &[char], name: &[char]) -> Option<Context> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(slice(&clean, opening, end), 0).is_some() {
        return None;
    }
    let fence = re(r"\s*\}\s*while\s*\(\s*0\s*\)");
    let loops: Vec<(usize, usize)> = loops_of(&clean, opening, end).into_iter().filter(|&(_, stop)| fence.match_at(&clean, stop).is_none()).collect();
    let word = rx(&[&cs(&format!(r"^[ \t]*(?:s32|int)\s+({ID})\s*;"))], MULTILINE);
    let region = slice(&clean, opening, end);
    let words: Vec<Text> = word.find_all(region).iter().map(|m| region[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let bl = blocks(&clean, opening, end);
    Some(Context { clean, opening, end, blocks: bl, loops, words })
}

fn re(p: &str) -> Regex {
    super::pattern_repairs::re(p)
}

fn free(c: &Context, local: &[char], start: usize, stop: usize) -> bool {
    dead(&c.clean, c.end, &c.blocks, &c.loops, &st(local), stop, start)
}

fn spare(c: &Context, indent_len: usize, hit_start: usize, hit_end: usize, used: &[Option<Text>]) -> Vec<Text> {
    let (start, stop) = (hit_start + indent_len, hit_end);
    let mut out = vec![];
    for local in &c.words {
        if !used.iter().any(|u| u.as_deref() == Some(local.as_slice())) && free(c, local, start, stop) {
            out.push(local.clone());
        }
    }
    out.truncate(CHOICES);
    out
}

fn narrow_return(c: &Context, callee: &[char]) -> Option<((usize, usize), i32)> {
    let p = rr(&format!(r"(?m)^[ \t]*(?:extern\s+)?(?P<type>{ID})\s+{}\s*\([^;{{}}]*\)\s*;", st(callee)));
    let head = slice(&c.clean, 0, c.opening);
    let found = p.find_all(head);
    if found.len() != 1 {
        return None;
    }
    let kind = st(named(head, &found[0], &p, "type").unwrap());
    let shift = match kind.as_str() {
        "s16" => 16,
        "s8" => 24,
        _ => return None,
    };
    if re(&format!(r"\b{}\s*\(", st(callee))).find_all(slice_from(&c.clean, c.opening)).len() != 1 {
        return None;
    }
    let g = p.names["type"];
    Some(((found[0][2 * g].unwrap(), found[0][2 * g + 1].unwrap()), shift))
}

fn in_words(c: &Context, x: &[char]) -> bool {
    c.words.iter().any(|w| w.as_slice() == x)
}

fn products(c: &Context) -> Vec<Change> {
    let p = product();
    let mut edits = vec![];
    for hit in finditer(&p, &c.clean, c.opening, c.end) {
        let x = named(&c.clean, &hit, &p, "x").unwrap();
        let by = named(&c.clean, &hit, &p, "by");
        if in_words(c, x) {
            if let Some(by) = by {
                if by != x {
                    let indent = named(&c.clean, &hit, &p, "indent").unwrap();
                    let mut text = x.to_vec();
                    text.extend(cs(" = "));
                    text.extend_from_slice(named(&c.clean, &hit, &p, "call").unwrap());
                    text.push(';');
                    text.extend_from_slice(indent);
                    text.extend_from_slice(x);
                    text.extend(cs(" *= "));
                    text.extend_from_slice(by);
                    text.push(';');
                    edits.push((start_of(&hit, &p, "x"), hit[1].unwrap(), text, vec![]));
                }
            }
        }
    }
    edits
}

fn extensions(c: &Context, spare_index: usize) -> Vec<Change> {
    let p = product();
    let mut edits = vec![];
    for hit in finditer(&p, &c.clean, c.opening, c.end) {
        let x = named(&c.clean, &hit, &p, "x").unwrap();
        if !in_words(c, x) {
            continue;
        }
        let callee = named(&c.clean, &hit, &p, "callee").unwrap();
        let narrow = narrow_return(c, callee);
        let by = named(&c.clean, &hit, &p, "by");
        let indent = named(&c.clean, &hit, &p, "indent").unwrap();
        let spares = match &narrow {
            Some(_) => spare(c, indent.len(), hit[0].unwrap(), hit[1].unwrap(), &[Some(x.to_vec()), by.map(|b| b.to_vec())]),
            None => vec![],
        };
        if spares.len() <= spare_index {
            continue;
        }
        let (prototype, shift) = narrow.unwrap();
        let local = &spares[spare_index];
        let mut text = local.clone();
        text.extend(cs(" = "));
        text.extend_from_slice(named(&c.clean, &hit, &p, "call").unwrap());
        text.extend(cs(&format!(" << {shift};")));
        text.extend_from_slice(indent);
        text.extend_from_slice(x);
        text.extend(cs(" = "));
        text.extend_from_slice(local);
        text.extend(cs(&format!(" >> {shift};")));
        if let Some(by) = by {
            text.extend_from_slice(indent);
            text.extend_from_slice(x);
            text.extend(cs(" *= "));
            text.extend_from_slice(by);
            text.push(';');
        }
        edits.push((start_of(&hit, &p, "x"), hit[1].unwrap(), text, vec![(prototype.0, prototype.1, cs("s32"))]));
    }
    edits
}

fn stores(c: &Context, spare_index: usize) -> Vec<Change> {
    let mut edits = vec![];
    let p = shifted();
    for hit in finditer(&p, &c.clean, c.opening, c.end) {
        let x = named(&c.clean, &hit, &p, "x").or_else(|| named(&c.clean, &hit, &p, "y")).unwrap();
        let k = named(&c.clean, &hit, &p, "k").or_else(|| named(&c.clean, &hit, &p, "j")).unwrap();
        let dest_start = start_of(&hit, &p, "dest");
        if !in_words(c, x) || !free(c, x, dest_start, hit[1].unwrap()) {
            continue;
        }
        let indent = named(&c.clean, &hit, &p, "indent").unwrap();
        let dest = named(&c.clean, &hit, &p, "dest").unwrap();
        let mut text = x.to_vec();
        text.extend(cs(" >>= "));
        text.extend_from_slice(k);
        text.push(';');
        if named(&c.clean, &hit, &p, "neg").is_some() {
            let spares = spare(c, indent.len(), hit[0].unwrap(), hit[1].unwrap(), &[Some(x.to_vec())]);
            if spares.is_empty() {
                continue;
            }
            let local = &spares[spare_index.min(spares.len() - 1)];
            text.extend_from_slice(indent);
            text.extend_from_slice(local);
            text.extend(cs(" = -"));
            text.extend_from_slice(x);
            text.push(';');
            text.extend_from_slice(indent);
            text.extend_from_slice(dest);
            text.extend(cs(" = "));
            text.extend_from_slice(local);
            text.push(';');
        } else {
            text.extend_from_slice(indent);
            text.extend_from_slice(dest);
            text.extend(cs(" = "));
            text.extend_from_slice(x);
            text.push(';');
        }
        edits.push((dest_start, hit[1].unwrap(), text, vec![]));
    }
    let n = negated();
    for hit in finditer(&n, &c.clean, c.opening, c.end) {
        let x = named(&c.clean, &hit, &n, "x").unwrap();
        let indent = named(&c.clean, &hit, &n, "indent").unwrap();
        let spares = if in_words(c, x) { spare(c, indent.len(), hit[0].unwrap(), hit[1].unwrap(), &[Some(x.to_vec())]) } else { vec![] };
        if !spares.is_empty() {
            let local = &spares[spare_index.min(spares.len() - 1)];
            let mut text = local.clone();
            text.extend(cs(" = -"));
            text.extend_from_slice(x);
            text.push(';');
            text.extend_from_slice(indent);
            text.extend_from_slice(named(&c.clean, &hit, &n, "dest").unwrap());
            text.extend(cs(" = "));
            text.extend_from_slice(local);
            text.push(';');
            edits.push((start_of(&hit, &n, "dest"), hit[1].unwrap(), text, vec![]));
        }
    }
    edits
}

fn apply(source: &[char], edits: &[&Change]) -> Text {
    let mut spans: BTreeMap<usize, (usize, Text)> = BTreeMap::new();
    for (start, end, text, more) in edits.iter().map(|e| &**e) {
        if spans.iter().any(|(&s, (e, _))| *start < *e && s < *end) {
            continue;
        }
        spans.insert(*start, (*end, text.clone()));
        for (s, e, replacement) in more {
            spans.insert(*s, (*e, replacement.clone()));
        }
    }
    let mut source = source.to_vec();
    for (start, (end, text)) in spans.iter().rev() {
        let mut out = slice(&source, 0, *start).to_vec();
        out.extend_from_slice(text);
        out.extend_from_slice(slice_from(&source, *end));
        source = out;
    }
    source
}

fn renamed(source: &[char], c: &Context) -> Vec<Text> {
    let p = product();
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&p, &c.clean, c.opening, c.end) {
        let x = named(&c.clean, &hit, &p, "x").unwrap();
        let at = start_of(&hit, &p, "x");
        let by = named(&c.clean, &hit, &p, "by");
        let Some(by) = by else { continue };
        if !in_words(c, x) || re(&format!(r"\b{}\b", st(x))).find_all(slice(&c.clean, c.opening, at)).len() > 1 {
            continue;
        }
        let indent = named(&c.clean, &hit, &p, "indent").unwrap();
        for local in spare(c, indent.len(), hit[0].unwrap(), hit[1].unwrap(), &[Some(x.to_vec()), Some(by.to_vec())]) {
            if re(&format!(r"(?<![\w.>]){}\b", st(&local))).search(slice(&c.clean, at, c.end), 0).is_some() {
                continue;
            }
            let mut text = source.to_vec();
            let uses: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){}\b", st(x)))
                .find_all(slice(&c.clean, 0, c.end))
                .iter()
                .map(|m| (m[0].unwrap(), m[1].unwrap()))
                .filter(|&(s, _)| s >= at)
                .collect();
            for &(s, e) in uses.iter().rev() {
                let mut next = text[..s].to_vec();
                next.extend_from_slice(&local);
                next.extend_from_slice(&text[e..]);
                text = next;
            }
            out.push(text);
        }
    }
    out.truncate(CHOICES * 2);
    out
}

fn steps(source: &[char], c: &Context, singles: bool) -> Vec<Text> {
    let mut children = vec![];
    let prods = products(c);
    for index in 0..CHOICES {
        let exts = extensions(c, index);
        let stor = stores(c, index);
        let mut groups: Vec<Vec<&Change>> = vec![];
        groups.push(exts.iter().chain(prods.iter()).chain(stor.iter()).collect());
        for e in &exts {
            groups.push(std::iter::once(e).chain(prods.iter()).chain(stor.iter()).collect());
        }
        groups.push(exts.iter().chain(prods.iter()).collect());
        groups.push(prods.iter().chain(stor.iter()).collect());
        groups.push(exts.iter().chain(stor.iter()).collect());
        for g in groups {
            children.push(apply(source, &g));
        }
        if singles {
            for e in exts.iter().chain(stor.iter()) {
                children.push(apply(source, &[e]));
            }
        }
    }
    if singles {
        for e in &prods {
            children.push(apply(source, &[e]));
        }
    }
    children
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(c) = context(source, name) else { return vec![] };
    let mut children = steps(source, &c, true);
    for r in renamed(source, &c) {
        let inner = context(&r, name);
        children.push(r.clone());
        if let Some(inner) = inner {
            children.extend(steps(&r, &inner, false));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for child in children {
        if !seen.contains(&child) {
            seen.push(child.clone());
            if child != source {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_product_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
